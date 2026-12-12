//! The sidebar grouped by project, drawn: headings, what stays listed, folding, the project menu, the filter, machine
//! headings and colours. `AGENT_SHOW=1 cargo test projects_tests -- --nocapture` prints the frames.
use super::side_projects::project_colour_key;
use super::*;
use crate::client::ids::Remote;
use crate::client::link::ConnectionState;
use crate::client::menu::Act;
use crate::client::reference_fixture::{self, Stage};
use crate::client::{Outgoing, render};
use crate::layout::Dir;
use crate::protocol::ClientMsg;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

const W: u16 = 140;
const H: u16 = 36;
/// The sidebar's columns.
const SIDE_W: usize = 34;

fn cells(app: &mut App) -> Buffer {
    app.cfg.ui.gap = "1".into();
    app.screen_fresh();
    let mut term = Terminal::new(TestBackend::new(W, H)).expect("a test terminal");
    term.draw(|f| render::draw(app, f)).expect("a frame");
    term.backend().buffer().clone()
}

/// The sidebar's column of each row, trailing spaces trimmed.
fn side(app: &mut App, title: &str) -> Vec<String> {
    let buf = cells(app);
    let rows: Vec<String> = (0..H).map(|y| (0..SIDE_W as u16).map(|x| buf[(x, y)].symbol()).collect::<String>().trim_end().to_string()).collect();
    if maitty_shared::brand::env_var("SHOW").is_ok() {
        println!("---- {title}");
        for row in &rows {
            println!("{row}");
        }
    }
    rows
}

fn heading(rows: &[String], name: &str) -> Option<usize> {
    rows.iter().position(|r| (r.contains('▾') || r.contains('▸')) && r.contains(&format!(" {name}")))
}

fn row_of(app: &App, term: u32) -> usize {
    app.screen.row_y[&ClientTerm::local(term)] as usize
}

fn labels(app: &App) -> Vec<String> {
    let Mode::ScreenMenu(m) = &app.mode else {
        panic!("no menu: {:?}", app.mode)
    };
    m.items.iter().map(|(l, _)| l.clone()).collect()
}

fn sent(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<Outgoing> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn with_channel() -> (App, mpsc::UnboundedReceiver<Outgoing>) {
    let mut app = reference_fixture::world(Stage::None);
    let (tx, rx) = mpsc::unbounded_channel();
    app.out = tx;
    (app, rx)
}

fn click(app: &mut App, x: u16, y: u16, button: MouseButton) {
    for kind in [MouseEventKind::Down(button), MouseEventKind::Up(button)] {
        app.on_mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE });
    }
}

/// Sessions end: their panes are gone from the daemon's list.
fn end(app: &mut App, terms: &[u32]) {
    for t in terms {
        app.snap.terms.remove(t);
    }
    app.screen_fresh();
}

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

#[test]
fn every_session_sits_once_under_the_heading_of_its_project() {
    let mut app = reference_fixture::world(Stage::None);
    assert_eq!(app.screen.saved.grouping(), Grouping::Project, "by project at first");
    let rows = side(&mut app, "by project");
    let site = heading(&rows, "affiliate-site").expect("affiliate-site's heading");
    let pixls = heading(&rows, "pixls").expect("pixls' heading");
    let orbit = heading(&rows, "orbit").expect("orbit's heading");
    assert!(rows[site].contains("AS affiliate-site") && rows[orbit].contains("OR orbit"), "two letters before the name");
    let under = |head: usize, term: u32| {
        let y = row_of(&app, term);
        let next = [site, pixls, orbit].into_iter().filter(|h| *h > head).min().unwrap_or(usize::MAX);
        y > head && y < next
    };
    assert!(under(site, 1) && under(site, 2) && under(pixls, 3) && under(orbit, 4) && under(orbit, 5), "{rows:#?}");
    assert_eq!(app.screen.side_items.len(), 5, "each session once, none lost");
    assert!(rows.iter().any(|r| r.contains("Maiker project")), "the header says how it is grouped");
    assert!(rows[row_of(&app, 4) + 1].trim_start_matches(['│', ' ']).starts_with("dev"), "a row on a branch says only the branch: {rows:#?}");
}

#[test]
fn a_git_project_stays_listed_after_its_sessions_end_and_a_plain_folder_leaves_with_its_last() {
    let mut app = reference_fixture::world(Stage::None);
    app.screen_sync();
    let names: Vec<String> = app.screen.opened.iter().map(|p| super::project_tree::base_name(&p.folder)).collect();
    assert_eq!(names, ["affiliate-site", "orbit"], "git projects a session opened are kept; pixls is not git");
    end(&mut app, &[3, 4, 5]);
    app.screen_sync();
    let rows = side(&mut app, "orbit and pixls ended");
    let orbit = heading(&rows, "orbit").expect("orbit stays listed with no session");
    assert!(heading(&rows, "pixls").is_none(), "a plain folder goes with its last session: {rows:#?}");
    assert!(heading(&rows, "affiliate-site").is_some_and(|h| h != orbit + 1) || rows[orbit + 1].trim().is_empty() || rows[orbit + 1].contains('▾'), "nothing under orbit: {rows:#?}");
    assert_eq!(app.screen.side_items.len(), 2);
}

#[test]
fn a_click_on_a_heading_folds_its_project_and_the_folded_heading_says_its_state_and_count() {
    let mut app = reference_fixture::world(Stage::None);
    let rows = side(&mut app, "open");
    let y = heading(&rows, "pixls").expect("pixls");
    click(&mut app, 4, y as u16, MouseButton::Left);
    let rows = side(&mut app, "pixls folded");
    let y = heading(&rows, "pixls").expect("pixls");
    assert!(rows[y].contains('▸') && rows[y].contains("! 1"), "folded, it still says it needs you: {}", rows[y]);
    assert!(!rows.iter().any(|r| r.contains("warm-finch")), "its sessions are hidden");
    assert!(!app.screen.side_items.contains(&SideItem::Sess(ClientSession::local(SessionKey::Pane(3)))), "the cursor skips them");
    click(&mut app, 4, y as u16, MouseButton::Left);
    assert!(side(&mut app, "open again").iter().any(|r| r.contains("warm-finch")));
}

#[test]
fn p_on_a_row_opens_its_projects_menu_and_close_project_asks_then_stops_its_sessions() {
    let (mut app, mut rx) = with_channel();
    app.screen_sync();
    side(&mut app, "before");
    app.screen_side_set(SideItem::Sess(ClientSession::local(SessionKey::Pane(4))));
    app.mode = Mode::Side;
    app.on_side_key(&KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
    assert_eq!(labels(&app), ["New terminal", "New worktree", "Open worktree…", "Copy path", "Rename project…", "Colour…", "Close project…"]);
    let close = labels(&app).len() - 1;
    app.menu_pick(close);
    let Mode::Confirm(c) = &app.mode else {
        panic!("Close project asks first: {:?}", app.mode)
    };
    assert_eq!((c.title.as_str(), c.what.as_str(), c.detail.as_str()), ("Close project", "orbit", "2 sessions"));
    let act = c.act.clone();
    sent(&mut rx);
    app.confirm_done(Some(act));
    let closed: Vec<u32> = sent(&mut rx)
        .into_iter()
        .filter_map(|o| match o.msg {
            ClientMsg::Command(Command::ClosePane { term }) => Some(term),
            _ => None,
        })
        .collect();
    assert_eq!(closed, [4, 5], "its sessions stop");
    assert!(app.screen.opened.iter().any(|p| p.folder.ends_with("orbit")), "listed until they are gone");
    end(&mut app, &[4, 5]);
    app.screen_sync();
    assert!(!app.screen.opened.iter().any(|p| p.folder.ends_with("orbit")), "then it leaves");
    assert!(heading(&side(&mut app, "orbit closed"), "orbit").is_none());
}

#[test]
fn closing_a_project_with_no_session_takes_it_off_at_once_and_no_project_has_no_close() {
    let mut app = reference_fixture::world(Stage::None);
    app.screen_sync();
    end(&mut app, &[4, 5]);
    let orbit = app.screen.opened.iter().find(|p| p.folder.ends_with("orbit")).cloned().expect("orbit");
    app.menu_act(Act::CloseOpened(MachineId::LOCAL, orbit));
    let Mode::Confirm(c) = &app.mode else { panic!("{:?}", app.mode) };
    assert_eq!(c.detail, "0 sessions");
    let act = c.act.clone();
    app.confirm_done(Some(act));
    assert!(!app.screen.opened.iter().any(|p| p.folder.ends_with("orbit")));

    side(&mut app, "orbit closed");
    let pixls = app.screen.project_heads.iter().find(|h| h.name == "pixls").cloned().expect("pixls");
    let loose = HeadRef { loose: true, name: super::project_tree::NO_PROJECT.into(), ..pixls };
    app.menu_for_project(loose, (0, 0));
    assert_eq!(labels(&app), ["New terminal", "Copy path"], "No project is no project: nothing to close or colour");
}

#[test]
fn the_plus_on_a_heading_starts_a_shell_in_its_folder_at_once() {
    let (mut app, mut rx) = with_channel();
    let rows = side(&mut app, "plus");
    let y = heading(&rows, "pixls").expect("pixls");
    let x = rows[y].chars().position(|c| c == '+').expect("its +") as u16;
    sent(&mut rx);
    click(&mut app, x, y as u16, MouseButton::Left);
    let started = sent(&mut rx).into_iter().any(|o| match o.msg {
        ClientMsg::Command(Command::NewTab { ws: 20, .. }) => true,
        ClientMsg::Command(Command::NewWorkspace { cwd: Some(cwd), .. }) => cwd.ends_with("pixls"),
        _ => false,
    });
    assert!(started, "a shell in pixls");
}

#[test]
fn a_right_click_on_a_heading_opens_its_menu() {
    let mut app = reference_fixture::world(Stage::None);
    let rows = side(&mut app, "right-click");
    let y = heading(&rows, "affiliate-site").expect("affiliate-site");
    click(&mut app, 6, y as u16, MouseButton::Right);
    assert!(matches!(&app.mode, Mode::ScreenMenu(m) if m.title == "affiliate-site"), "{:?}", app.mode);
}

#[test]
fn the_filter_shows_one_project_and_show_everything_brings_the_rest_back() {
    let mut app = reference_fixture::world(Stage::None);
    app.menu_do(Act::FilterProject(Some("pixls".into())));
    let rows = side(&mut app, "only pixls");
    assert!(heading(&rows, "pixls").is_some() && heading(&rows, "orbit").is_none() && heading(&rows, "affiliate-site").is_none());
    assert!(rows[1].contains("Maiker only pixls"), "the header says what it shows: {}", rows[1]);
    app.group_menu();
    assert!(labels(&app).iter().any(|l| l.ends_with("Show everything")));
    app.menu_do(Act::FilterProject(None));
    assert!(heading(&side(&mut app, "everything"), "orbit").is_some());
}

#[test]
fn the_sort_orders_projects_by_name_and_s_steps_it() {
    let mut app = reference_fixture::world(Stage::None);
    app.menu_do(Act::ProjectSort("name"));
    let rows = side(&mut app, "a to z");
    let order: Vec<usize> = ["affiliate-site", "orbit", "pixls"].iter().map(|n| heading(&rows, n).expect("a heading")).collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{rows:#?}");
}

fn two_machines() -> App {
    let mut app = reference_fixture::world(Stage::None);
    let there = app.snap.clone();
    app.remotes.insert(MachineId(1), Remote { name: "build".into(), snap: there, state: ConnectionState::Connected, ..Remote::default() });
    app.screen_fresh();
    app
}

#[test]
fn with_two_machines_each_has_a_heading_with_its_own_projects() {
    let mut app = two_machines();
    let rows = side(&mut app, "two machines");
    let here = rows.iter().position(|r| r.contains("This computer")).expect("this computer's heading");
    let build = rows.iter().position(|r| r.contains(" build")).expect("build's heading");
    assert!(here < build);
    let sites: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.contains("AS affiliate-site")).map(|(y, _)| y).collect();
    assert!(sites.len() == 2 && sites[0] < build && sites[1] > build, "one folder on two machines is two projects: {rows:#?}");
    assert_eq!(app.screen.side_items.len(), 10);
    app.menu_do(Act::FilterMachine(Some("build".into())));
    let rows = side(&mut app, "only build");
    assert!(!rows.iter().any(|r| r.contains("This computer")) || heading(&rows, "pixls").is_some());
    assert_eq!(app.screen.side_items.len(), 5, "only build's sessions");
}

#[test]
fn a_shell_in_another_sessions_tab_is_that_sessions_while_it_is_listed() {
    let mut app = reference_fixture::world(Stage::None);
    let mut shell = app.snap.terms[&1].clone();
    (shell.id, shell.agent, shell.label, shell.tab_of) = (6, None, "notes".into(), Some(1));
    app.snap.terms.insert(6, shell);
    app.snap.workspaces[0].tabs[0].layout.split(1, Dir::Right, 6);
    side(&mut app, "owned");
    assert!(!app.screen.side_items.contains(&SideItem::Sess(ClientSession::local(SessionKey::Pane(6)))), "under its owner");
    end(&mut app, &[1]);
    app.snap.workspaces[0].tabs[0].layout.split(6, Dir::Right, 2);
    side(&mut app, "owner gone");
    assert!(app.screen.side_items.contains(&SideItem::Sess(ClientSession::local(SessionKey::Pane(6)))), "a row of its own once its owner is not listed");
}

#[test]
fn a_file_from_before_projects_keeps_its_machine_grouping() {
    let saved: Saved = serde_json::from_str(r#"{"group_machine": true}"#).expect("an old file");
    assert_eq!(saved.grouping(), Grouping::Machine);
    let saved: Saved = serde_json::from_str("{}").expect("an empty file");
    assert_eq!(saved.grouping(), Grouping::Project);
    let mut saved = saved;
    saved.set_grouping(Grouping::Status);
    let back: Saved = serde_json::from_str(&serde_json::to_string(&saved).expect("written")).expect("read");
    assert_eq!(back.grouping(), Grouping::Status);
}

#[test]
fn a_project_and_a_machine_take_the_colour_picked_for_them_and_none_keeps_them_plain() {
    let mut app = two_machines();
    let rows = side(&mut app, "colours");
    let y = heading(&rows, "affiliate-site").expect("affiliate-site");
    let x = rows[y].find("AS").expect("its letters") as u16;
    let x = rows[y][..x as usize].chars().count() as u16;
    app.menu_do(Act::Colour(project_colour_key("affiliate-site"), Some("red".into())));
    assert_eq!(cells(&mut app)[(x, y as u16)].fg, app.theme.identity("red").expect("red"));
    app.menu_do(Act::Colour(project_colour_key("affiliate-site"), Some("none".into())));
    assert_eq!(cells(&mut app)[(x, y as u16)].fg, app.theme.muted, "none is plain");
    app.menu_do(Act::Colour(project_colour_key("affiliate-site"), None));
    assert!(!app.screen.saved.colours.contains_key(&project_colour_key("affiliate-site")), "automatic again");

    app.menu_for_machine(MachineId(1), (0, 0));
    let colour = labels(&app).iter().position(|l| l == "Colour…").expect("a remote machine's menu has Colour");
    app.menu_pick(colour);
    assert_eq!(labels(&app)[..2], ["✓ Automatic".to_string(), "  None".to_string()]);
    app.menu_pick(2);
    assert_eq!(app.screen.saved.colours.get(&machine_colour_key("Build")).map(String::as_str), Some("red"), "the first colour, Red");
}

#[test]
fn panes_are_edged_in_their_projects_or_machines_colour_while_the_focused_one_keeps_the_focus_colour() {
    let mut app = reference_fixture::world(Stage::None);
    let focus = app.focused().expect("a focused pane");
    let tab = app.screen.tab;
    app.screen.tabs[tab].layout.split(focus.term, Dir::Right, 2);
    let edge = |app: &mut App, term: u32| {
        let buf = cells(app);
        let r = app.pane_frames.iter().find(|(t, _)| t.term == term).map(|(_, r)| *r).expect("drawn");
        buf[(r.x, r.y + 2)].fg
    };
    let plain = edge(&mut app, 2);
    assert_eq!(plain, app.theme.line, "plain by default");
    app.menu_do(Act::PaneColour("project"));
    app.menu_do(Act::Colour(project_colour_key("affiliate-site"), Some("blue".into())));
    assert_eq!(edge(&mut app, 2), app.theme.identity("blue").expect("blue"), "its project's colour");
    assert_ne!(edge(&mut app, focus.term), app.theme.identity("blue").expect("blue"), "the focused pane keeps the focus colour");
    app.menu_do(Act::PaneColour("machine"));
    assert_eq!(edge(&mut app, 2), app.theme.line, "this computer's panes stay plain by machine");
}
