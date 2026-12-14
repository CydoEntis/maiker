//! Files for a pane on another machine: its daemon lists the folders and reads and saves the
//! markdown documents, and nothing is read from this computer's disk.
//! `AGENT_SHOW=1 cargo test remote_files -- --nocapture` prints the frames.

use super::*;
use crate::client::ids::{MachineId, Remote};
use crate::client::reference_fixture::{Layout, Stage, raw_text, world};
use crate::conversation::ConversationFileEntry;
use crate::protocol::Reply;
use maitty_shared::repo::{RepoReply, RepoRequest};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const THERE: MachineId = MachineId(1);
const VERSION: &str = "14-00000000000000ab";

/// Two machines, with one of build's panes in front.
fn on_build() -> (App, mpsc::UnboundedReceiver<Outgoing>) {
    let mut app = world(Stage::None);
    let (tx, rx) = mpsc::unbounded_channel();
    app.out = tx;
    let there = app.snap.clone();
    app.remotes.insert(THERE, Remote { name: "build".into(), snap: there, ..Remote::default() });
    app.screen_fresh();
    let tab = app.snap_of(THERE).unwrap().active().unwrap().tab().unwrap();
    app.cmd_on(THERE, Command::FocusPane { term: tab.focus });
    app.screen_focus(ClientTerm::on(THERE, tab.focus));
    (app, rx)
}

fn sent(rx: &mut mpsc::UnboundedReceiver<Outgoing>) -> Vec<Outgoing> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

/// The repository questions sent, by machine.
fn repo_asks(out: &[Outgoing]) -> Vec<(MachineId, RepoRequest, u64)> {
    out.iter()
        .filter_map(|o| match &o.msg {
            ClientMsg::Query(Query::Repo { request, tag, .. }) => Some((o.machine, request.clone(), *tag)),
            _ => None,
        })
        .collect()
}

fn ask_for(out: &[Outgoing], wanted: &RepoRequest) -> u64 {
    repo_asks(out)
        .into_iter()
        .find(|(machine, request, _)| *machine == THERE && request == wanted)
        .map(|(_, _, tag)| tag)
        .unwrap_or_else(|| panic!("{wanted:?} was not asked of build: {out:?}"))
}

fn saves(out: &[Outgoing]) -> Vec<(MachineId, String, String, Option<String>, u64)> {
    out.iter()
        .filter_map(|o| match &o.msg {
            ClientMsg::Command(Command::SaveFile { path, contents, version, tag, .. }) => {
                Some((o.machine, path.clone(), contents.clone(), version.clone(), *tag))
            }
            _ => None,
        })
        .collect()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    app.remote_files_tick();
}

fn ctrl(app: &mut App, c: char) {
    app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn frame(app: &mut App, title: &str) -> String {
    let text = raw_text(app, Layout::Floating, 140, 34, "unicode");
    if maitty_shared::brand::env_var("SHOW").is_ok() {
        println!("---- {title}\n{text}");
    }
    text
}

fn entry(name: &str, is_directory: bool) -> ConversationFileEntry {
    ConversationFileEntry { name: name.into(), is_directory }
}

fn answer(app: &mut App, tag: u64, reply: RepoReply) {
    app.on_machine_server(THERE, ServerMsg::Reply(Reply::Repo { tag, reply }));
    app.remote_files_tick();
}

fn files(app: &App) -> &views::FilesTree {
    match &app.view {
        Some(View::Files(v)) => v,
        _ => panic!("Files is not open"),
    }
}

/// Files open on build's pane, its top folder listed: `docs/`, `main.rs` and `README.md`.
fn open_listed() -> (App, mpsc::UnboundedReceiver<Outgoing>) {
    let (mut app, mut rx) = on_build();
    sent(&mut rx);
    app.act(Action::Files);
    assert!(app.notice.is_none(), "no local-only refusal: {:?}", app.notice);
    let out = sent(&mut rx);
    assert!(out.iter().all(|o| o.machine == THERE), "nothing is asked of this computer: {out:?}");
    let tag = ask_for(&out, &RepoRequest::Tree { path: None });
    answer(&mut app, tag, RepoReply::Tree(vec![entry("docs", true), entry("main.rs", false), entry("README.md", false)]));
    (app, rx)
}

/// `README.md` chosen and read, as `text` with `version`.
fn readme_read(text: &str, version: &str) -> (App, mpsc::UnboundedReceiver<Outgoing>) {
    let (mut app, mut rx) = open_listed();
    sent(&mut rx);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    let tag = ask_for(&sent(&mut rx), &RepoRequest::FileStamped { path: "README.md".into() });
    answer(&mut app, tag, RepoReply::FileStamped { text: text.into(), version: version.into() });
    (app, rx)
}

#[test]
fn another_machines_folders_are_listed_by_its_daemon_one_at_a_time() {
    let (mut app, mut rx) = open_listed();
    let shown = frame(&mut app, "files on build");
    assert!(shown.contains("on build") && shown.contains("docs") && shown.contains("README.md"), "{shown}");
    sent(&mut rx);
    press(&mut app, KeyCode::Right);
    let tag = ask_for(&sent(&mut rx), &RepoRequest::Tree { path: Some("docs".into()) });
    press(&mut app, KeyCode::Down);
    assert!(repo_asks(&sent(&mut rx)).is_empty(), "a folder is asked for once");
    answer(&mut app, tag, RepoReply::Tree(vec![entry("guide.md", false), entry("..", true), entry("a/b", false)]));
    let names: Vec<String> = files(&app).all.iter().map(|n| n.rel.clone()).collect();
    assert_eq!(names, ["docs", "docs/guide.md", "main.rs", "README.md"], "names that are not one name are dropped");
    assert!(frame(&mut app, "docs opened").contains("guide.md"));
}

#[test]
fn a_markdown_document_is_read_there_and_any_other_file_stays_there() {
    let (mut app, mut rx) = readme_read("# Shop API\n\nRuns the shop.\n", VERSION);
    let shown = frame(&mut app, "README drawn");
    assert!(shown.contains("Shop API") && shown.contains("Runs the shop."), "{shown}");
    press(&mut app, KeyCode::Up);
    assert!(repo_asks(&sent(&mut rx)).is_empty(), "a source file is not read: {:?}", app.view.as_ref().map(|_| ()));
    let other = frame(&mut app, "main.rs stays there");
    assert!(other.contains("Only Markdown documents open from build;") && other.contains("its other files stay there."), "{other}");
    // The editor and opener here are this computer's.
    press(&mut app, KeyCode::Char('o'));
    assert!(app.notice.as_ref().is_some_and(|(m, _, e)| *e && m.contains("it opens there")), "{:?}", app.notice);
    press(&mut app, KeyCode::Char('i'));
    assert!(files(&app).edit.is_none());
}

#[test]
fn a_document_is_saved_there_against_the_version_read() {
    let (mut app, mut rx) = readme_read("# Shop\n", VERSION);
    press(&mut app, KeyCode::Char('i'));
    assert!(files(&app).edit.is_some(), "{:?}", app.notice);
    press(&mut app, KeyCode::End);
    for c in " API".chars() {
        press(&mut app, KeyCode::Char(c));
    }
    sent(&mut rx);
    ctrl(&mut app, 's');
    let asked = saves(&sent(&mut rx));
    assert_eq!(asked.len(), 1, "one save");
    let (machine, path, contents, version, tag) = asked[0].clone();
    assert_eq!((machine, path.as_str(), contents.as_str(), version.as_deref()), (THERE, "README.md", "# Shop API\n", Some(VERSION)));

    // Changed there meanwhile: nothing written, and Ctrl+S again overwrites on purpose.
    answer(&mut app, tag, RepoReply::ChangedOnDisk);
    assert!(app.notice.as_ref().is_some_and(|(m, _, e)| *e && m.contains("changed since you opened it")), "{:?}", app.notice);
    ctrl(&mut app, 's');
    let again = saves(&sent(&mut rx));
    assert_eq!(again[0].3, None, "an overwrite carries no version");
    answer(&mut app, again[0].4, RepoReply::Saved { version: "15-00000000000000cd".into() });
    assert!(app.notice.as_ref().is_some_and(|(m, _, e)| !*e && m.contains("saved README.md")), "{:?}", app.notice);
    assert!(files(&app).edit.as_ref().is_some_and(|ed| !ed.dirty));
    let shown = frame(&mut app, "saved on build");
    assert!(shown.contains("editing"), "{shown}");
}

#[test]
fn a_document_with_characters_that_cannot_show_is_read_only() {
    let (mut app, _rx) = readme_read("# Title\u{1b}]0;owned\u{7}\nbody\u{202e}\n", VERSION);
    let shown = frame(&mut app, "cleaned document");
    assert!(shown.contains("Title") && !shown.contains('\u{1b}') && !shown.contains('\u{202e}'), "{shown}");
    press(&mut app, KeyCode::Char('i'));
    assert!(files(&app).edit.is_none());
    assert!(app.notice.as_ref().is_some_and(|(m, _, _)| m.contains("read only here")), "{:?}", app.notice);
}

#[test]
fn an_answer_that_is_not_what_was_asked_is_refused() {
    let (mut app, mut rx) = on_build();
    sent(&mut rx);
    app.act(Action::Files);
    let tag = ask_for(&sent(&mut rx), &RepoRequest::Tree { path: None });
    answer(&mut app, tag, RepoReply::File("secret".into()));
    assert!(files(&app).all.is_empty());
    assert!(app.notice.as_ref().is_some_and(|(m, _, e)| *e && m.contains("did not ask for")), "{:?}", app.notice);
    assert!(frame(&mut app, "refused").contains("did not ask for"));
}

#[test]
fn a_refusal_or_no_answer_from_that_machine_says_so() {
    let (mut app, mut rx) = on_build();
    sent(&mut rx);
    app.act(Action::Files);
    sent(&mut rx);
    app.on_machine_server(THERE, ServerMsg::Error("The selected project path is not a directory".into()));
    app.remote_files_tick();
    let refused = frame(&mut app, "refused");
    assert!(refused.contains("Could not list the files:") && refused.contains("is not a direct"), "{refused}");
    assert!(repo_asks(&sent(&mut rx)).is_empty(), "a folder that failed is not asked again");

    app.view = None;
    app.act(Action::Files);
    if let Some(View::Files(v)) = &mut app.view
        && let Some(remote) = v.remote.as_mut()
    {
        remote.age_questions(Duration::from_secs(31));
    }
    app.remote_files_tick();
    let shown = frame(&mut app, "no answer");
    assert!(shown.contains("build did not answer"), "{shown}");
}

#[test]
fn the_files_key_closes_another_machines_files_again() {
    let (mut app, _rx) = open_listed();
    app.act(Action::Files);
    assert!(app.view.is_none(), "closed by the key that opened it");
}
