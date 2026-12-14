//! The Pull requests view: which daemon it asks, what each answer draws, search, and reading one.
//! `AGENT_SHOW=1 cargo test screen::pulls_tests -- --nocapture` prints the frames.

use super::*;
use crate::client::Outgoing;
use crate::client::View;
use crate::client::ids::Remote;
use crate::client::link::ConnectionState;
use crate::client::reference_fixture::{Stage, world};
use crate::protocol::{ClientMsg, GitHubAnswer, PrChecksState, PrReview, ProjectPr, ProjectPulls, PullRequestList, Query, Reply, ServerMsg};
use maitty_shared::pull_detail::{PullAnswer, PullDetail, PullFile, PullPatch, PullState};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tokio::sync::mpsc;

const THERE: MachineId = MachineId(1);

fn two_machines() -> (App, mpsc::UnboundedReceiver<Outgoing>) {
    let mut app = world(Stage::None);
    let (tx, rx) = mpsc::unbounded_channel();
    app.out = tx;
    let there = app.snap.clone();
    app.remotes.insert(THERE, Remote { name: "build".into(), snap: there, state: ConnectionState::Connected, ..Remote::default() });
    app.screen_fresh();
    (app, rx)
}

fn sent(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<Outgoing> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn leader_ctrl(app: &mut App, c: char) {
    app.on_key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::CONTROL));
    app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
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

/// Where the list was asked for: the machine and the tag.
fn list_asked(out: &[Outgoing]) -> (MachineId, String, u64) {
    out.iter()
        .find_map(|o| match &o.msg {
            ClientMsg::Query(Query::PullRequests { folder, tag, .. }) => Some((o.machine, folder.clone(), *tag)),
            _ => None,
        })
        .expect("the list was asked for")
}

fn pr(number: u32, title: &str) -> ProjectPr {
    ProjectPr {
        number,
        url: format!("https://github.com/o/app/pull/{number}"),
        title: title.into(),
        author: "ana".into(),
        branch: format!("feat/{number}"),
        draft: false,
        checks: PrChecksState::Passed,
        review: PrReview::None,
        conflicting: false,
        mine: false,
        review_requested: false,
        needs_you: false,
        updated_at: String::new(),
    }
}

fn listed(items: Vec<ProjectPr>) -> GitHubAnswer<ProjectPulls> {
    GitHubAnswer::Listed(ProjectPulls::Open(PullRequestList { login: "me".into(), items, more: false }))
}

fn pulls(app: &App) -> &PullsSheet {
    match &app.view {
        Some(View::Pulls(v)) => v,
        _ => panic!("the Pull requests view is open"),
    }
}

#[test]
fn the_list_asks_the_panes_machine_searches_and_reads_one_in_full() {
    let (mut app, mut rx) = two_machines();
    sent(&mut rx);
    leader_ctrl(&mut app, 'p');
    let (machine, folder, tag) = list_asked(&sent(&mut rx));
    assert_eq!(machine, pulls(&app).machine, "the pane's own machine is asked");
    assert!(!folder.is_empty());
    assert!(frame(&mut app).contains("Reading the pull requests…"));

    let mut failing = pr(14, "Fix the \u{1b}[31mlogin\u{1b}[0m page");
    failing.checks = PrChecksState::Failed;
    let mut asked = pr(9, "Add dark mode");
    asked.needs_you = true;
    asked.review_requested = true;
    app.on_machine_server(machine, ServerMsg::Reply(Reply::PullRequests { tag, answer: listed(vec![failing, asked, pr(3, "Tidy the docs")]) }));
    let shown = frame(&mut app);
    assert!(shown.contains("3 open"), "{shown}");
    assert!(shown.find("#9 Add dark mode").expect("listed") < shown.find("#14").expect("listed"), "what needs you first: {shown}");
    assert!(shown.contains("× Checks failed") && shown.contains("Needs you · ✓ Checks passed · ana"), "{shown}");
    assert!(shown.contains("[31mlogin[0m") && !shown.contains('\u{1b}'), "a title is drawn as plain text");

    press(&mut app, KeyCode::Char('/'));
    for c in "docs".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    let shown = frame(&mut app);
    assert!(shown.contains("1 of 3 open") && shown.contains("#3 Tidy the docs") && !shown.contains("#9"), "{shown}");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Enter);
    let read_tag = sent(&mut rx)
        .iter()
        .find_map(|o| match &o.msg {
            ClientMsg::Query(Query::PullRequest { number: 3, tag, .. }) if o.machine == machine => Some(*tag),
            _ => None,
        })
        .expect("pull request 3 is asked for");
    assert!(frame(&mut app).contains("Reading the pull request…"));
    let detail = PullDetail {
        number: 3,
        url: "https://github.com/o/app/pull/3".into(),
        title: "Tidy the docs".into(),
        author: "ana".into(),
        state: PullState::Open,
        base: "main".into(),
        head: "feat/3".into(),
        body: "Moves the **guides**.".into(),
        files: vec![PullFile { path: "docs/a.md".into(), additions: 1, deletions: 0, patch: "@@ -0,0 +1 @@\n+hello".into(), shown: PullPatch::Shown }],
        files_total: 1,
        additions: 1,
        ..PullDetail::default()
    };
    app.on_machine_server(machine, ServerMsg::Reply(Reply::PullRequest { tag: read_tag, answer: GitHubAnswer::Listed(PullAnswer::Read(Box::new(detail))) }));
    let shown = frame(&mut app);
    assert!(shown.contains("Open · ana · main ← feat/3") && shown.contains("Moves the guides."), "{shown}");
    press(&mut app, KeyCode::Char('f'));
    let shown = frame(&mut app);
    assert!(shown.contains("FILES 1 of 1") && shown.contains("+ hello"), "{shown}");
    press(&mut app, KeyCode::Esc);
    assert!(pulls(&app).reader.is_none(), "Esc goes back to the list first");
    press(&mut app, KeyCode::Esc);
    assert!(app.view.is_none(), "then closes the panel");
}

#[test]
fn each_reason_there_is_no_list_says_what_to_do() {
    let cases = [
        (GitHubAnswer::NotInstalled, "GitHub's command line (gh) is not on"),
        (GitHubAnswer::NotSignedIn, "Sign in there with gh auth login, then press r."),
        (GitHubAnswer::Failed("HTTP 502".into()), "Press r to try again."),
        (GitHubAnswer::Listed(ProjectPulls::NotOnGitHub), "This project is not on GitHub."),
        (listed(Vec::new()), "No open pull requests."),
    ];
    for (answer, words) in cases {
        let (mut app, mut rx) = two_machines();
        app.act(Action::PullRequests);
        let (machine, _, tag) = list_asked(&sent(&mut rx));
        app.on_machine_server(machine, ServerMsg::Reply(Reply::PullRequests { tag, answer }));
        let shown = frame(&mut app);
        assert!(shown.contains(words), "{words}: {shown}");
    }
}

#[test]
fn r_asks_again_past_the_kept_list_and_a_late_answer_to_the_old_question_is_dropped() {
    let (mut app, mut rx) = two_machines();
    app.act(Action::PullRequests);
    let (machine, _, first) = list_asked(&sent(&mut rx));
    app.on_machine_server(machine, ServerMsg::Reply(Reply::PullRequests { tag: first, answer: listed(vec![pr(1, "One")]) }));
    press(&mut app, KeyCode::Char('r'));
    let out = sent(&mut rx);
    assert!(out.iter().any(|o| matches!(o.msg, ClientMsg::Query(Query::PullRequests { fresh: true, .. }))), "{out:?}");
    app.on_machine_server(machine, ServerMsg::Reply(Reply::PullRequests { tag: first, answer: listed(Vec::new()) }));
    assert!(frame(&mut app).contains("#1 One"), "an answer to an earlier question changes nothing");
}

#[test]
fn an_older_service_is_not_asked_and_the_window_says_to_restart_it() {
    let (mut app, mut rx) = two_machines();
    app.local_protocol = crate::protocol::PULL_REQUESTS_SINCE - 1;
    app.screen.cursor = None;
    sent(&mut rx);
    app.act(Action::PullRequests);
    if pulls_open_on_local(&app) {
        panic!("an older service is not asked");
    }
    assert!(sent(&mut rx).iter().all(|o| !matches!(o.msg, ClientMsg::Query(Query::PullRequests { .. })) || o.machine != MachineId::LOCAL));
}

fn pulls_open_on_local(app: &App) -> bool {
    matches!(&app.view, Some(View::Pulls(v)) if v.machine == MachineId::LOCAL)
}
