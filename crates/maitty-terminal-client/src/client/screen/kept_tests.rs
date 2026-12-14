//! The Worktrees view: which daemon is asked for what, how a machine's answer is grouped and
//! vetted, and the way into a repository's clean-up and back.
//! `AGENT_SHOW=1 cargo test screen::kept::tests -- --nocapture` prints the frames.

use super::*;
use crate::client::Outgoing;
use crate::client::ids::Remote;
use crate::client::reference_fixture::{Stage, world};
use crate::protocol::{Command, Reply, ServerMsg};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

const THERE: MachineId = MachineId(1);
const DOWN: MachineId = MachineId(2);

fn machines() -> (App, mpsc::UnboundedReceiver<Outgoing>) {
    let mut app = world(Stage::None);
    let (tx, rx) = mpsc::unbounded_channel();
    app.out = tx;
    let there = app.snap.clone();
    app.remotes.insert(
        THERE,
        Remote {
            name: "build".into(),
            snap: there,
            state: ConnectionState::Connected,
            ..Remote::default()
        },
    );
    app.remotes.insert(
        DOWN,
        Remote {
            name: "laptop".into(),
            state: ConnectionState::Connecting,
            ..Remote::default()
        },
    );
    app.screen_fresh();
    (app, rx)
}

fn sent(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<Outgoing> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn asked_list(out: &[Outgoing]) -> Vec<MachineId> {
    out.iter()
        .filter(|o| matches!(o.msg, ClientMsg::Query(Query::KeptWorktrees)))
        .map(|o| o.machine)
        .collect()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn frame(app: &mut App, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).expect("a test terminal");
    term.draw(|f| crate::client::render::draw(app, f))
        .expect("a frame");
    let buf = term.backend().buffer().clone();
    let rows: Vec<String> = (0..h)
        .map(|y| {
            (0..w)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect();
    if maitty_shared::brand::env_var("SHOW").is_ok() {
        rows.iter().for_each(|r| println!("{r}"));
    }
    rows.join("\n")
}

fn entry(repo: &str, path: &str, branch: &str, main: bool) -> WorktreeEntry {
    WorktreeEntry {
        path: path.into(),
        branch: branch.into(),
        main,
        repo: repo.into(),
    }
}

#[test]
fn a_machines_answer_is_grouped_by_repository_and_one_keeping_nothing_is_left_out() {
    let list = vec![
        entry("shop", "/srv/shop", "main", true),
        entry("shop", "/home/me/.maiker/worktrees/shop/fix", "fix", false),
        entry("blog", "/srv/blog", "main", true),
        // A bare repository lists no main checkout: its worktrees begin a repository of their own.
        entry(
            "mirror",
            "/home/me/.maiker/worktrees/mirror/look",
            "(abc1234)",
            false,
        ),
        entry("api", "/srv/api", "dev", true),
        entry("api", "/home/me/.maiker/worktrees/api/a", "a", false),
        entry("api", "/home/me/.maiker/worktrees/api/b", "b", false),
    ];
    let repos = by_repository(list);
    let shape: Vec<(&str, Option<&Path>, usize)> = repos
        .iter()
        .map(|r| (r.name.as_str(), r.main.as_deref(), r.linked.len()))
        .collect();
    assert_eq!(
        shape,
        [
            ("shop", Some(Path::new("/srv/shop")), 1),
            ("mirror", None, 1),
            ("api", Some(Path::new("/srv/api")), 2),
        ]
    );
}

#[test]
fn every_connected_machine_is_asked_and_each_answers_for_its_own_section() {
    let (mut app, mut rx) = machines();
    sent(&mut rx);
    app.act(Action::AllWorktrees);
    assert_eq!(
        asked_list(&sent(&mut rx)),
        [MachineId::LOCAL, THERE],
        "a machine that is not connected is not asked"
    );
    let shown = frame(&mut app, 100, 30);
    assert!(shown.contains("laptop is not connected."), "{shown}");
    app.on_machine_server(
        THERE,
        ServerMsg::Reply(Reply::Worktrees(vec![
            entry("shop", "/srv/shop", "main", true),
            entry("shop", "/srv/wt/shop/fix-login", "fix-login", false),
        ])),
    );
    app.on_server(ServerMsg::Reply(Reply::Worktrees(Vec::new())));
    let shown = frame(&mut app, 100, 30);
    for want in [
        "This computer",
        "no worktrees kept here",
        "build",
        "shop",
        "/srv/shop",
        "fix-login",
    ] {
        assert!(shown.contains(want), "{want}: {shown}");
    }
    // Merge runs git here: another machine's row refuses it in words and sends nothing.
    press(&mut app, KeyCode::Char('m'));
    assert!(sent(&mut rx).is_empty());
    let (said, _, error) = app.notice.clone().expect("a toast");
    assert!(
        error && said.contains("not offered for another machine"),
        "{said}"
    );
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Normal));
}

#[test]
fn a_list_naming_a_folder_that_is_not_plain_is_refused_and_its_machine_says_so() {
    let (mut app, mut rx) = machines();
    app.act(Action::AllWorktrees);
    sent(&mut rx);
    app.on_machine_server(
        THERE,
        ServerMsg::Reply(Reply::Worktrees(vec![entry(
            "shop",
            "/srv/wt/\u{202e}fix",
            "fix",
            false,
        )])),
    );
    let Mode::Kept(v) = &app.mode else {
        panic!("the view stays open")
    };
    let there = v
        .machines
        .iter()
        .find(|m| m.machine == THERE)
        .expect("its section");
    assert!(
        matches!(&there.list, KeptList::Missing(why) if why.contains("refused")),
        "{:?}",
        there.list
    );
}

#[test]
fn a_repositorys_clean_up_asks_its_machine_and_closing_it_comes_back_to_the_view() {
    let (mut app, mut rx) = machines();
    app.act(Action::AllWorktrees);
    app.on_server(ServerMsg::Reply(Reply::Worktrees(Vec::new())));
    app.on_machine_server(
        THERE,
        ServerMsg::Reply(Reply::Worktrees(vec![
            entry("shop", "/srv/shop", "main", true),
            entry("shop", "/srv/wt/shop/fix-login", "fix-login", false),
        ])),
    );
    sent(&mut rx);
    press(&mut app, KeyCode::Enter);
    let Mode::Tidy(v) = &app.mode else {
        panic!("the clean-up list, not {:?}", app.mode)
    };
    assert_eq!(
        (v.machine, v.repo.as_path()),
        (THERE, Path::new("/srv/shop"))
    );
    assert!(
        sent(&mut rx).iter().any(|o| o.machine == THERE
            && matches!(&o.msg, ClientMsg::Query(Query::WorktreeStanding { folder, .. }) if folder == Path::new("/srv/wt/shop/fix-login"))),
        "where it stands is asked of the machine it is on"
    );
    press(&mut app, KeyCode::Esc);
    assert!(
        matches!(app.mode, Mode::Kept(_)),
        "Esc goes back to the view"
    );
    assert_eq!(
        asked_list(&sent(&mut rx)),
        [MachineId::LOCAL, THERE],
        "which reads every list again"
    );

    // Removing from there: the view comes back, and reads that machine again once it is done.
    app.on_machine_server(
        THERE,
        ServerMsg::Reply(Reply::Worktrees(vec![
            entry("shop", "/srv/shop", "main", true),
            entry("shop", "/srv/wt/shop/fix-login", "fix-login", false),
        ])),
    );
    press(&mut app, KeyCode::Enter);
    app.on_machine_server(
        THERE,
        ServerMsg::Reply(Reply::WorktreeStanding(Some(crate::tidy::Standing {
            merged: true,
            ..Default::default()
        }))),
    );
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Confirm(_)), "Remove asks first");
    press(&mut app, KeyCode::Enter);
    let out = sent(&mut rx);
    assert!(
        out.iter().any(|o| o.machine == THERE
            && matches!(&o.msg, ClientMsg::Command(Command::TidyWorktrees { .. }))),
        "{out:?}"
    );
    assert!(matches!(&app.mode, Mode::Kept(v) if v.removing == Some(THERE)));
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Ok));
    assert_eq!(asked_list(&sent(&mut rx)), [THERE]);
}
